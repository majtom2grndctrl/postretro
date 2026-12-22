//! One edit run as a transaction on the document tree: selections resolve
//! once against the file as read; operations then change the tree in
//! order, each seeing what the earlier ones left; the result prints,
//! re-parses and is checked before anything is written.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

pub(crate) mod decimal;
pub(crate) mod facing;
pub(crate) mod lock;
pub(crate) mod new_face;
pub(crate) mod ops;
pub(crate) mod report;
pub(crate) mod solids;
#[cfg(test)]
mod tests;
pub(crate) mod translate;
pub(crate) mod uv;

use super::document::{Document, Entity, Label, NodeId, Surface};
use super::exact::{Q, Solid};

/// What the result must hold once written, checked against the re-parsed
/// text.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Post {
    /// Entity `entity` holds `key` with `value`, or lacks it for `None`.
    Key {
        entity: NodeId,
        key: String,
        value: Option<String>,
    },
    /// The entity or brush is gone.
    Absent(NodeId),
    /// The entity or brush is there.
    Present(NodeId),
    /// Brush `brush` reads back, exactly, as `solid`.
    Shape { brush: NodeId, solid: Box<Solid> },
    /// The brushes' exact volumes sum to `volume`: a cut conserves volume.
    Volume { brushes: Vec<NodeId>, volume: Q },
    /// Face line `line` of brush `brush` carries texture `texture`.
    Texture {
        brush: NodeId,
        line: usize,
        texture: String,
    },
    /// Face line `line` of brush `brush` carries `surface`, by value.
    Surface {
        brush: NodeId,
        line: usize,
        surface: Box<Surface>,
    },
}

/// The run's working tree, beside the document as read.
pub(crate) struct Transaction<'a> {
    pub(crate) before: &'a Document,
    pub(crate) doc: Document,
    posts: Vec<Post>,
    /// A test's way to make the printed text wrong.
    #[cfg(test)]
    pub(crate) corrupt: Option<fn(&mut String)>,
}

/// A transaction that passed its checks: the text to write and the tree it
/// stands for.
pub(crate) struct Finished {
    pub(crate) text: String,
    pub(crate) doc: Document,
}

impl<'a> Transaction<'a> {
    pub(crate) fn new(before: &'a Document) -> Self {
        Self {
            before,
            doc: before.clone(),
            posts: Vec::new(),
            #[cfg(test)]
            corrupt: None,
        }
    }

    /// Record what the result must hold. The last operation on a node
    /// decides: a key's requirement replaces an earlier one on the same
    /// entity and key; a node's absence replaces every earlier requirement
    /// on it, keys included; its presence replaces an earlier absence.
    pub(crate) fn require(&mut self, post: Post) {
        match &post {
            Post::Key { entity, key, .. } => self.posts.retain(|held| {
                !matches!(held, Post::Key { entity: e, key: k, .. } if e == entity && k == key)
            }),
            Post::Absent(id) => self.posts.retain(|held| match held {
                Post::Key { entity, .. } => entity != id,
                Post::Absent(node) | Post::Present(node) => node != id,
                Post::Shape { brush, .. }
                | Post::Texture { brush, .. }
                | Post::Surface { brush, .. } => brush != id,
                Post::Volume { brushes, .. } => !brushes.contains(id),
            }),
            Post::Present(id) => self
                .posts
                .retain(|held| !matches!(held, Post::Absent(gone) if gone == id)),
            Post::Shape { brush, .. } => self
                .posts
                .retain(|held| !matches!(held, Post::Shape { brush: b, .. } if b == brush)),
            Post::Texture { brush, line, .. } | Post::Surface { brush, line, .. } => {
                self.posts.retain(|held| {
                    !matches!(held, Post::Texture { brush: b, line: l, .. }
                        | Post::Surface { brush: b, line: l, .. } if b == brush && l == line)
                })
            }
            Post::Volume { .. } => {}
        }
        self.posts.push(post);
    }

    /// The working entity `id`, if the run has not removed it.
    pub(crate) fn entity_mut(&mut self, id: NodeId) -> Option<&mut Entity> {
        self.doc.entities.iter_mut().find(|entity| entity.id == id)
    }

    pub(crate) fn entity(&self, id: NodeId) -> Option<&Entity> {
        self.doc.entities.iter().find(|entity| entity.id == id)
    }

    /// Renumber comments, print, re-parse and check. A failure is an
    /// internal error: nothing may be written.
    pub(crate) fn finish(mut self) -> Result<Finished, String> {
        renumber(self.before, &mut self.doc);
        #[allow(unused_mut)]
        let mut text = self.doc.print();
        #[cfg(test)]
        if let Some(corrupt) = self.corrupt {
            corrupt(&mut text);
        }
        let wrong = |what: &str| format!("internal error: the edited map {what}; nothing written");
        let reparsed = Document::parse(text.clone())
            .map_err(|error| wrong(&format!("does not parse ({error})")))?;
        if let Some(fault) = structure_fault(&self.doc, &reparsed) {
            return Err(wrong(&fault));
        }
        for post in &self.posts {
            if !holds(post, &self.doc, &reparsed) {
                return Err(wrong(&format!(
                    "breaks an operation's postcondition ({post:?})"
                )));
            }
        }
        Ok(Finished {
            text,
            doc: self.doc,
        })
    }
}

/// Renumber `// entity N` and `// brush N` comments that were TrenchBroom's
/// exact `0..n` sequence in the file as read, labelling new entities and
/// brushes the same way; any other sequence stays as written.
fn renumber(before: &Document, doc: &mut Document) {
    let newline = doc.newline;
    let label = |kind: &str, number: usize| Label {
        before: format!("// {kind} "),
        number,
        after: newline.to_string(),
    };
    let entities_numbered = before
        .entities
        .iter()
        .enumerate()
        .all(|(index, entity)| entity.label.as_ref().is_some_and(|l| l.number == index));
    let brushes_numbered = |entity: &Entity| {
        entity
            .brushes
            .iter()
            .enumerate()
            .all(|(index, brush)| brush.label.as_ref().is_some_and(|l| l.number == index))
    };
    // A file whose every brush carries its number labels new brushes too.
    let file_numbers_brushes =
        before.brush_count() > 0 && before.entities.iter().all(brushes_numbered);
    let before_by_id = before.entities_by_id();
    for (index, entity) in doc.entities.iter_mut().enumerate() {
        if entities_numbered {
            match entity.label.as_mut() {
                Some(existing) => renumbered(existing, index),
                None => entity.label = Some(label("entity", index)),
            }
        }
        let numbered = match before_by_id.get(&entity.id) {
            Some(old) => {
                !old.brushes.is_empty() && brushes_numbered(old)
                    || old.brushes.is_empty() && file_numbers_brushes
            }
            None => file_numbers_brushes,
        };
        if numbered {
            for (number, brush) in entity.brushes.iter_mut().enumerate() {
                match brush.label.as_mut() {
                    Some(existing) => renumbered(existing, number),
                    None => brush.label = Some(label("brush", number)),
                }
            }
        }
    }
}

/// Gives `existing` the number `number`. A label written with leading
/// zeros keeps them while its number holds; a new number is written plain,
/// as TrenchBroom writes it. `merge-brushes` renumbers by the same rule.
pub(crate) fn renumbered(existing: &mut Label, number: usize) {
    if existing.number != number {
        existing
            .before
            .truncate(existing.before.trim_end_matches('0').len());
        existing.number = number;
    }
}

/// Whether the re-parsed tree holds what the working tree says, node for
/// node: keys, brushes and faces by value.
fn structure_fault(doc: &Document, reparsed: &Document) -> Option<String> {
    if doc.entities.len() != reparsed.entities.len() {
        return Some("has an unplanned entity count".to_string());
    }
    for (index, (want, got)) in doc.entities.iter().zip(&reparsed.entities).enumerate() {
        if want.properties != got.properties {
            return Some(format!("has unplanned keys (entity {index})"));
        }
        if want.brushes.len() != got.brushes.len() {
            return Some(format!("has an unplanned brush count (entity {index})"));
        }
        for (brush, (a, b)) in want.brushes.iter().zip(&got.brushes).enumerate() {
            let same = a.faces.len() == b.faces.len()
                && a.faces
                    .iter()
                    .zip(&b.faces)
                    .all(|(x, y)| x.points == y.points && x.surface == y.surface);
            if !same {
                return Some(format!(
                    "has an unplanned brush (entity {index}, brush {brush})"
                ));
            }
        }
    }
    None
}

/// Whether `post` holds in `reparsed`. The re-parse numbers its nodes
/// afresh, so a node is found by its place in `doc`, which
/// [`structure_fault`] has matched to `reparsed` entity for entity and
/// brush for brush. A key and a present node are read in `reparsed` at that
/// place; an absent node has no place, so its absence is read in `doc` and
/// carries over through that match.
fn holds(post: &Post, doc: &Document, reparsed: &Document) -> bool {
    match post {
        Post::Key { entity, key, value } => doc
            .entity_position(*entity)
            .and_then(|position| reparsed.entities.get(position))
            .is_some_and(|entity| entity.property(key) == value.as_deref()),
        Post::Absent(id) => doc.entity_position(*id).is_none() && doc.brush_position(*id).is_none(),
        Post::Shape { brush, solid } => reparsed_brush(doc, reparsed, *brush)
            .and_then(|held| Solid::of_brush(held).ok())
            .is_some_and(|read| read.same_as(solid)),
        Post::Volume { brushes, volume } => {
            let mut sum = <Q as num_traits::Zero>::zero();
            for &brush in brushes {
                match reparsed_brush(doc, reparsed, brush)
                    .and_then(|held| Solid::of_brush(held).ok())
                {
                    Some(read) => sum += read.volume,
                    None => return false,
                }
            }
            &sum == volume
        }
        Post::Texture {
            brush,
            line,
            texture,
        } => reparsed_brush(doc, reparsed, *brush)
            .and_then(|held| held.faces.get(*line))
            .is_some_and(|face| &face.surface.texture == texture),
        Post::Surface {
            brush,
            line,
            surface,
        } => reparsed_brush(doc, reparsed, *brush)
            .and_then(|held| held.faces.get(*line))
            .is_some_and(|face| face.surface == **surface),
        Post::Present(id) => match doc.entity_position(*id) {
            Some(position) => reparsed.entities.get(position).is_some(),
            None => doc.brush_position(*id).is_some_and(|(entity, held)| {
                reparsed
                    .entities
                    .get(entity)
                    .is_some_and(|entity| held < entity.brushes.len())
            }),
        },
    }
}

/// Brush `id` of `doc` as `reparsed` holds it, at the same place.
fn reparsed_brush<'a>(
    doc: &Document,
    reparsed: &'a Document,
    id: NodeId,
) -> Option<&'a crate::map::document::Brush> {
    let (entity, held) = doc.brush_position(id)?;
    reparsed.entities.get(entity)?.brushes.get(held)
}
