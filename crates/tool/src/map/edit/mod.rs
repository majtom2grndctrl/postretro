//! One edit run as a transaction on the document tree: selections resolve
//! once against the file as read; operations then change the tree in
//! order, each seeing what the earlier ones left; every node they changed
//! prints and is read back, and before a write the whole map is.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

pub(crate) mod decimal;
pub(crate) mod facing;
pub(crate) mod ids;
pub(crate) mod lock;
pub(crate) mod new_face;
pub(crate) mod ops;
mod places;
mod posts;
pub(crate) mod report;
pub(crate) mod solids;
#[cfg(test)]
mod tests;
pub(crate) mod transform;
pub(crate) mod uv;

use places::Places;
pub(crate) use posts::Post;
use posts::Posts;

use super::document::{Brush, Document, Entity, Label, NodeId};

/// The run's working tree, beside the document as read.
pub(crate) struct Transaction<'a> {
    pub(crate) before: &'a Document,
    pub(crate) doc: Document,
    /// Where `doc`'s nodes stand.
    places: Places,
    posts: Posts,
    /// A test's way to make the printed text wrong.
    #[cfg(test)]
    pub(crate) corrupt: Option<fn(&mut String)>,
}

/// A run that passed its checks: the map it leaves, and the text to write.
pub(crate) struct Finished {
    pub(crate) doc: Document,
    pub(crate) text: String,
}

impl<'a> Transaction<'a> {
    pub(crate) fn new(before: &'a Document) -> Self {
        Self {
            before,
            doc: before.clone(),
            places: Places::of(before),
            posts: Posts::default(),
            #[cfg(test)]
            corrupt: None,
        }
    }

    /// Record what the result must hold.
    pub(crate) fn require(&mut self, post: Post) {
        self.posts.require(post);
    }

    /// What the operations so far require, in the order made.
    pub(crate) fn posts(&self) -> impl Iterator<Item = &Post> {
        self.posts.iter()
    }

    /// The working entity `id`, if the run has not removed it.
    pub(crate) fn entity_mut(&mut self, id: NodeId) -> Option<&mut Entity> {
        let position = self.entity_position(id)?;
        self.doc.entities.get_mut(position)
    }

    pub(crate) fn entity(&self, id: NodeId) -> Option<&Entity> {
        let position = self.entity_position(id)?;
        self.doc.entities.get(position)
    }

    /// The position of entity `id` in the working tree.
    pub(crate) fn entity_position(&self, id: NodeId) -> Option<usize> {
        self.places.entity(&self.doc, id)
    }

    /// The entity and brush positions of brush `id` in the working tree.
    pub(crate) fn brush_position(&self, id: NodeId) -> Option<(usize, usize)> {
        self.places.brush(&self.doc, id)
    }

    /// Working brush `id`, if the run has not removed it.
    pub(crate) fn brush(&self, id: NodeId) -> Option<&Brush> {
        let (entity, held) = self.brush_position(id)?;
        self.doc.entities[entity].brushes.get(held)
    }

    /// Put the working tree's entities in the order `order` gives.
    pub(crate) fn reorder(&mut self, order: impl FnOnce(Vec<Entity>) -> Vec<Entity>) {
        self.doc.entities = order(std::mem::take(&mut self.doc.entities));
        self.locate();
    }

    /// Read every node's place again, after nodes went from between others.
    pub(crate) fn locate(&mut self) {
        self.places = Places::of(&self.doc);
    }

    /// Renumber comments, read back every node the run changed from the text
    /// it prints, and check what the operations require. The tree this
    /// leaves is the one a parse of its whole text gives, each node under
    /// the id the run knew it by; tests compare the two on every run. A
    /// failure is an internal error: nothing may be written.
    pub(crate) fn settle(mut self) -> Result<Document, String> {
        renumber(self.before, &mut self.doc);
        #[cfg(test)]
        let corrupt = self.corrupt;
        self.doc
            .reread(&|_text| {
                #[cfg(test)]
                if let Some(corrupt) = corrupt {
                    corrupt(_text);
                }
            })
            .map_err(|fault| wrong(&fault))?;
        self.locate();
        for post in self.posts.iter() {
            if !post.holds(&self.doc, &self.places) {
                return Err(wrong(&format!(
                    "breaks an operation's postcondition ({post:?})"
                )));
            }
        }
        #[cfg(test)]
        assert_eq!(
            self.doc.told(),
            Document::parse(self.doc.print()).expect("it parses").told(),
            "a tree read back in part is the one its whole text reads as"
        );
        Ok(self.doc)
    }

    /// Close the one edit of a map, ready to write.
    pub(crate) fn finish(self) -> Result<Finished, String> {
        let doc = self.settle()?;
        let text = proved(&doc)?;
        Ok(Finished { doc, text })
    }
}

fn wrong(what: &str) -> String {
    format!("internal error: the edited map {what}; nothing written")
}

/// The text of `doc`, proved to read back with the entities, keys, brushes
/// and faces `doc` holds. Every write passes through here, whole, however
/// little the run changed.
pub(crate) fn proved(doc: &Document) -> Result<String, String> {
    let text = doc.print();
    let reparsed = Document::parse(text.clone())
        .map_err(|error| wrong(&format!("does not parse ({error})")))?;
    match structure_fault(doc, &reparsed) {
        Some(fault) => Err(wrong(&fault)),
        None => Ok(text),
    }
}

/// Renumber `// entity N` and `// brush N` comments that were TrenchBroom's
/// exact `0..n` sequence in the file as read, labelling new entities and
/// brushes the same way; any other sequence stays as written.
fn renumber(before: &Document, doc: &mut Document) {
    let newline = doc.newline;
    let label = |kind: &str, number: usize| Label {
        before: format!("// {kind} ").into(),
        number,
        after: newline.into(),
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
    // A file whose every brush carries its number labels new brushes too, and
    // so does one with no brush yet that numbers its entities.
    let file_numbers_brushes = (before.brush_count() > 0 || entities_numbered)
        && before.entities.iter().all(brushes_numbered);
    let before_by_id = before.entities_by_id();
    for (index, entity) in doc.entities.iter_mut().enumerate() {
        if entities_numbered {
            match entity.label.as_mut() {
                Some(existing) => renumbered(existing, index),
                None => entity.label = Some(label("entity", index)),
            }
        }
        let numbered = match before_by_id.get(entity.id) {
            Some(old) => {
                !old.brushes.is_empty() && brushes_numbered(old)
                    || old.brushes.is_empty() && file_numbers_brushes
            }
            None => file_numbers_brushes,
        };
        // An entity already numbered stays the one its other trees hold.
        if numbered && !brushes_numbered(entity) {
            for (number, brush) in entity.edit().brushes.iter_mut().enumerate() {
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
        let plain = existing.before.trim_end_matches('0');
        if plain.len() < existing.before.len() {
            existing.before = plain.into();
        }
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
            if !a.same_faces(b) {
                return Some(format!(
                    "has an unplanned brush (entity {index}, brush {brush})"
                ));
            }
        }
    }
    None
}
