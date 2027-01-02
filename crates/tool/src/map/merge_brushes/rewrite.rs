//! Carrying merge results out on the document tree: whole face lines moved
//! or dropped, whole brushes dropped, brush comments renumbered.
//!
//! See: context/lib/build_pipeline.md §Map editing

use super::pool::Fate;
use super::rule::FaceSource;
use crate::map::document::{Entity, Face, Node};
use crate::map::edit::renumbered;

/// Carry out `fates` on `entity`, one fate per brush.
///
/// A merged brush is built from existing face lines, bytes unchanged: its
/// own surviving lines stay where they are and the lines it gained follow
/// its last one. No number is ever reformatted.
pub(crate) fn rewrite(entity: &mut Entity, fates: &[Fate]) {
    // TrenchBroom numbers an entity's brushes `// brush 0..n` and ignores
    // the comments on load. Renumbering the survivors writes what its next
    // save would, so that save shows no change the author did not make.
    // Comments that are not that exact sequence are someone else's and stay.
    let numbered = entity.brushes.iter().enumerate().all(|(index, brush)| {
        brush
            .label
            .as_ref()
            .is_some_and(|label| label.number == index)
    });
    let original: Vec<Vec<Face>> = entity
        .brushes
        .iter()
        .map(|brush| brush.faces.clone())
        .collect();

    let entity = entity.edit();
    let mut survivors = 0;
    for (index, (brush, fate)) in entity.brushes.iter_mut().zip(fates).enumerate() {
        if fate.is_removed() {
            continue;
        }
        if let Some(label) = brush.label.as_mut().filter(|_| numbered) {
            renumbered(label, survivors);
        }
        survivors += 1;

        let Fate::Rewritten(shape) = fate else {
            continue;
        };
        let sources = &shape.sources;
        let brush = brush.edit();
        // A dropped line's leading text joins the line that follows it.
        let mut carry = String::new();
        let mut faces = Vec::with_capacity(sources.len());
        for (face_index, mut face) in std::mem::take(&mut brush.faces).into_iter().enumerate() {
            let own = FaceSource {
                brush: index,
                face: face_index,
            };
            if sources.contains(&own) {
                face.source.lead.insert_str(0, &std::mem::take(&mut carry));
                faces.push(face);
            } else {
                carry.push_str(&face.source.lead);
            }
        }
        for source in sources.iter().filter(|source| source.brush != index) {
            let gained = &original[source.brush][source.face];
            faces.push(Face {
                points: gained.points,
                surface: gained.surface.clone(),
                source: Node {
                    lead: std::mem::take(&mut carry),
                    text: gained.source.text.clone(),
                },
            });
        }
        brush.tail.insert_str(0, &carry);
        brush.faces = faces;
    }
    let removed: Vec<bool> = fates.iter().map(Fate::is_removed).collect();
    entity.remove_brushes(&removed);
}

/// The faces of rewritten brush `index` in the order [`rewrite`] leaves them
/// on disk: its own surviving lines in file order, then the lines it gained
/// in the order `sources` names them.
pub(crate) fn written_order(
    index: usize,
    face_count: usize,
    sources: &[FaceSource],
) -> Vec<FaceSource> {
    let own = (0..face_count)
        .map(|face| FaceSource { brush: index, face })
        .filter(|source| sources.contains(source));
    let gained = sources
        .iter()
        .copied()
        .filter(|source| source.brush != index);
    own.chain(gained).collect()
}
