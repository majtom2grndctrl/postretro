//! What a face verb's selection reaches: faces. A selected brush, brush
//! entity, group, layer or worldspawn stands for every face it holds; a
//! face descriptor or a `kind:face` match stands for itself. Each face is
//! taken once however many selected objects reach it, so an operation,
//! a relative one included, applies to it once.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use super::{Session, refused};
use crate::map::document::NodeId;
use crate::map::index::Index;
use crate::map::index::descriptor::{self, Address, shell_word};
use crate::map::query;
use crate::map::verbs::Refusal;

/// One face of the map as read, and where the run finds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct HeldFace {
    /// View face index: `ObjectId::Face(face)` names it.
    pub(super) face: usize,
    /// View brush index: `ObjectId::Brush(brush)` names it for the lock
    /// test.
    pub(super) brush: usize,
    /// The brush's node, to find it in the working tree.
    pub(super) node: NodeId,
    /// The document entity holding the brush, as read: where a link places
    /// it.
    pub(super) entity: usize,
    /// The face's line among its brush's face lines.
    pub(super) line: usize,
}

/// The faces `terms` reach, each once, in file order. The objects they
/// select follow `--all` as every edit verb's do. A `region:` term refuses
/// and names the `in:` term that selects the region's members; a selection
/// that reaches no face refuses, as one that matches nothing does.
pub(super) fn select(
    session: &Session<'_>,
    terms: &[String],
    all: bool,
) -> Result<Vec<HeldFace>, Refusal> {
    let index = &session.index;
    let input = &session.opening.input;
    let regions: Vec<String> = terms
        .iter()
        .filter_map(|word| members_term(index, word).map(|members| (word, members)))
        .map(|(word, members)| {
            format!(
                "{} names the region itself, whose own entities move and remove take; \
                 to edit the faces of what lies in it, select {}",
                shell_word(word),
                shell_word(&members)
            )
        })
        .collect();
    if !regions.is_empty() {
        return Err(refused(input, &regions));
    }

    let selected = session.select(terms, all)?;
    let mut faces: Vec<usize> = selected
        .iter()
        .flat_map(|&object| query::faces_of(index, object))
        .collect();
    // View faces run in file order, so sorting puts them there, and
    // dropping repeats takes each face once.
    faces.sort_unstable();
    faces.dedup();
    if faces.is_empty() {
        let named: Vec<String> = selected
            .iter()
            .map(|&object| session.describe(object))
            .collect();
        let verb = if named.len() == 1 { "holds" } else { "hold" };
        return Err(refused(
            input,
            &[format!(
                "the selection reaches no face: {} {verb} none; select faces, brushes, \
                 brush entities, groups or layers",
                named.join(", ")
            )],
        ));
    }
    Ok(faces
        .into_iter()
        .map(|face| HeldFace::at(index, face))
        .collect())
}

impl HeldFace {
    /// View face `face` of the map as read.
    pub(super) fn at(index: &Index<'_>, face: usize) -> Self {
        let view = &index.view;
        let held = &view.faces[face];
        let (entity, at) = view.brushes[held.brush].source;
        Self {
            face,
            brush: held.brush,
            node: view.document.entities[entity].brushes[at].id,
            entity,
            line: held.line,
        }
    }
}

/// Face edits carry into no linked instance: each face inside an instance
/// of a link refuses the run, naming the link once.
pub(super) fn refuse_in_links(session: &mut Session<'_>, faces: &[HeldFace]) {
    for face in faces {
        let Some(place) = session.links.place(face.entity) else {
            continue;
        };
        let problem = format!(
            "a face of `link:{}` changes; face edits do not reach a linked group's other \
             instances, so make this edit in TrenchBroom",
            session.links.links[place.link].id
        );
        if !session.problems.contains(&problem) {
            session.problems.push(problem);
        }
    }
}

/// For a word that names a region itself, `region:<name>` alone or inside
/// a group scope, the `in:` term that selects the region's members. Text
/// the map prints for an object that is no region is that object's
/// descriptor, not a region term.
fn members_term(index: &Index<'_>, word: &str) -> Option<String> {
    let name = match descriptor::parse(word).ok()? {
        Address::Region(name) => name,
        Address::Scoped { inner, .. } => match *inner {
            Address::Region(name) => name,
            _ => return None,
        },
        _ => return None,
    };
    let printed = index.printed(word);
    if !printed.is_empty()
        && !printed
            .iter()
            .any(|&object| index.meta.region_for(object).is_some())
    {
        return None;
    }
    Some(format!("in:{name}"))
}
