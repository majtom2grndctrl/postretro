//! Turning merge results into the fewest byte edits: whole face lines moved
//! or dropped, whole brushes dropped, brush comments renumbered.
//!
//! See: context/lib/build_pipeline.md §Map editing

use super::pool::Fate;
use super::rule::FaceSource;
use crate::map::document::Entity;
use crate::map::edit::Edit;

/// The edits that carry out `fates` on `entity`, one fate per brush.
///
/// A merged brush is built from existing face lines, bytes unchanged: its
/// own surviving lines stay where they are and the lines it gained follow
/// its last one. No number is ever reformatted.
pub(crate) fn rewrite(text: &str, entity: &Entity, fates: &[Fate]) -> Vec<Edit> {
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

    let mut edits = Vec::new();
    let mut survivors = 0;
    for (index, (brush, fate)) in entity.brushes.iter().zip(fates).enumerate() {
        if fate.is_removed() {
            let start = brush
                .label
                .as_ref()
                .map_or(brush.block.start, |label| label.line.start);
            edits.push(Edit::delete(start..brush.block.end));
            continue;
        }
        if let Some(label) = brush.label.as_ref().filter(|_| numbered)
            && survivors != index
        {
            edits.push(Edit {
                range: label.number_span.clone(),
                replacement: survivors.to_string(),
            });
        }
        survivors += 1;

        let Fate::Rewritten(shape) = fate else {
            continue;
        };
        let sources = &shape.sources;
        for (face_index, face) in brush.faces.iter().enumerate() {
            let own = FaceSource {
                brush: index,
                face: face_index,
            };
            if !sources.contains(&own) {
                edits.push(Edit::delete(face.line.clone()));
            }
        }
        let gained: String = sources
            .iter()
            .filter(|source| source.brush != index)
            .map(|source| &text[entity.brushes[source.brush].faces[source.face].line.clone()])
            .collect();
        if let Some(last) = brush.faces.last().filter(|_| !gained.is_empty()) {
            edits.push(Edit::insert(last.line.end, gained));
        }
    }
    edits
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
