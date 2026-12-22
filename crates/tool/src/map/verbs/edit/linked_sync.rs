//! The faces a brush moved as a linked copy takes from its moved source, as
//! TrenchBroom's linked-group sync writes them.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::HashMap;

use super::Session;
use super::face_carry::{self, BrushIndex, Difference};
use super::rigid::Part;
use crate::map::document::{Brush, NodeId};
use crate::map::edit::transform::{centres, moved_points};
use crate::map::edit::uv;
use crate::map::merge::linked::Motion;
use crate::map::query::diff::textures::TextureSizes;

/// One face of a moved brush and its copy in another linked instance.
struct Sync<'d> {
    /// The source brush as read, and its part.
    source: (&'d Brush, Part),
    line: usize,
    /// The copy brush as read, its part, and the face's line in it.
    copy: (&'d Brush, Part, usize),
    /// From the source's instance into the copy's.
    motion: Motion,
    /// The copy's face and the source's, as read, and what the copy held
    /// otherwise than the source's carried, for the run's note.
    differed: Option<(usize, usize, Difference)>,
}

/// Give each face of a brush moved as a linked copy the moved source face
/// carried into its frame with texture lock, as TrenchBroom's linked sync
/// writes it: the sync re-clones the moved source instance into each other
/// instance through `brush.transform(…, true)` (`LinkedGroupUtils.cpp`).
/// The copy's own motion keeps the texture where it lies, but turns a Valve
/// 220 rotation field by the angle from the copy's own `u` to `v`, which a
/// mirror reverses, where the sync turns the source's. The points stay as
/// the copy's motion left them. A copy brush the run moves
/// some other way as well, inside a whole instance it moves, keeps its
/// motions. A copy face that, as read, drew its texture differently from the
/// source's carried, or held other flags, is noted, as a face verb's carry
/// notes it.
pub(super) fn sync_copies(session: &mut Session<'_>, sizes: &TextureSizes, brushes: &[Part]) {
    if !brushes.iter().any(|part| part.copy) {
        return;
    }
    let document = &session.opening.input.maps[0].document;
    // Each brush by its node as read, when it takes one motion.
    let mut single: HashMap<NodeId, Option<Part>> = HashMap::new();
    for &part in brushes {
        single
            .entry(part.read)
            .and_modify(|held| *held = None)
            .or_insert(Some(part));
    }
    let moved_once = |id: NodeId| single.get(&id).copied().flatten();
    let mut syncs: Vec<Sync<'_>> = Vec::new();
    let mut faces = BrushIndex::default();
    for &part in brushes {
        if part.motion.is_still() || part.copy || moved_once(part.read).is_none() {
            continue;
        }
        let Some((entity, at)) = document.brush_position(part.read) else {
            continue;
        };
        let Some(place) = session.links.place(entity) else {
            continue;
        };
        let source = &document.entities[entity].brushes[at];
        for line in 0..source.faces.len() {
            // A link that does not prove copies has refused the run already.
            let Ok(counterparts) = session.links.face_counterparts(document, place, at, line)
            else {
                continue;
            };
            let held = faces.face(&session.index, (entity, at), line);
            let differing =
                face_carry::differing(&session.index, &mut faces, held, &counterparts, sizes);
            for (counterpart, differed) in counterparts.iter().zip(differing) {
                let copy = &document.entities[counterpart.copy.entity].brushes[counterpart.brush];
                let Some(copy_part) = moved_once(copy.id).filter(|part| part.copy) else {
                    continue;
                };
                let differed = differed.map(|difference| {
                    let copy = faces.held_face(&session.index, counterpart);
                    (copy.face, held.face, difference)
                });
                syncs.push(Sync {
                    source: (source, part),
                    line,
                    copy: (copy, copy_part, counterpart.line),
                    motion: counterpart.copy.motion,
                    differed,
                });
            }
        }
    }
    for sync in syncs {
        let (source_read, source_part) = sync.source;
        let (copy_read, copy_part, copy_line) = sync.copy;
        let moved = |part: Part| {
            let (entity, held) = session.run.doc.brush_position(part.id)?;
            Some(session.run.doc.entities[entity].brushes[held].clone())
        };
        let (Some(source), Some(copy)) = (moved(source_part), moved(copy_part)) else {
            continue;
        };
        let (Some(line), Some(copy_line)) = (
            moved_line(source_read, &source, sync.line, &source_part.motion),
            moved_line(copy_read, &copy, copy_line, &copy_part.motion),
        ) else {
            continue;
        };
        let face = &source.faces[line];
        let centre = centres(&source.faces)[line];
        let size = sizes.size(&face.surface.texture);
        let mut synced = copy.faces[copy_line].clone();
        let surface = uv::transform_onto(face, centre, &sync.motion, &synced.points, size);
        if synced.surface == surface {
            continue;
        }
        synced.surface = surface;
        synced.source.text = None;
        if let Err(reason) = session.run.replace_face(copy.id, copy_line, synced) {
            session.problems.push(reason);
            continue;
        }
        if let Some((copy, source, difference)) = sync.differed {
            let note = face_carry::differed(session, copy, source, difference);
            session.notes.notes.push(note);
        }
    }
}

/// Where face `line` of `read` lands in `moved`, the brush carried by
/// `motion` and its faces re-sorted: the line that holds its points as the
/// motion writes them.
fn moved_line(read: &Brush, moved: &Brush, line: usize, motion: &Motion) -> Option<usize> {
    let points = moved_points(&read.faces[line].points, motion);
    moved.faces.iter().position(|face| face.points == points)
}
